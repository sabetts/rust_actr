(in-package :cl-user)

(defparameter *bench-full-stack-cycle*
  '((click (:target "b"))
    (visual (:target "B"))
    (audio (:digit 3 :expected "three"))
    (memory (:cue "bank" :expected "a"))
    (partial (:probe 5 :expected 4))
    (blend (:expected nil))
    (decision (:cue 45 :expected "a"))
    (decision (:cue 55 :expected "b"))
    (practice (:target "x"))))

(defparameter *bench-full-stack-visual-deadline-ms* 2000)

(defvar *bench-full-stack-window* nil)
(defvar *bench-full-stack-response* nil)
(defvar *bench-full-stack-response-time* nil)
(defvar *bench-full-stack-click-ready* nil)
(defvar *bench-full-stack-visual-ready* nil)
(defvar *bench-full-stack-device-installed* nil)
(defvar *bench-full-stack-block-index* 0)

(defun bench-full-stack-key (model key)
  (declare (ignore model))
  (setf *bench-full-stack-response* (string-downcase (princ-to-string key)))
  (when (null *bench-full-stack-response-time*)
    (setf *bench-full-stack-response-time* (get-time t))))

(defun bench-full-stack-speech (model text)
  (declare (ignore model))
  (setf *bench-full-stack-response* text)
  (when (null *bench-full-stack-response-time*)
    (setf *bench-full-stack-response-time* (get-time t))))

(defun bench-full-stack-click (target)
  (setf *bench-full-stack-response* (string-downcase (princ-to-string target)))
  (when (null *bench-full-stack-response-time*)
    (setf *bench-full-stack-response-time* (get-time t))))

(defun bench-full-stack-number-sims (left right)
  (when (and (numberp left) (numberp right))
    (- (/ (abs (- left right)) 100.0))))

(defun bench-full-stack-correct (kind outcome expected)
  (if (null outcome)
      nil
      (if (eq kind 'blend)
          t
          (string-equal (princ-to-string outcome) (princ-to-string expected)))))

(defun bench-full-stack-goal (kind spec)
  (case kind
    (click
     (list 'isa 'battery-goal 'task 'click 'state 'start
           'target (intern (string-upcase (getf spec :target)))))
    (visual
     (list 'isa 'battery-goal 'task 'visual 'state 'start
           'target (intern (string-upcase (getf spec :target)))))
    (audio
     (list 'isa 'battery-goal 'task 'audio 'state 'start))
    (memory
     (list 'isa 'battery-goal 'task 'memory 'state 'start
           'cue (intern (string-upcase (getf spec :cue)))))
    (partial
     (list 'isa 'battery-goal 'task 'partial 'state 'start
           'target (getf spec :probe)))
    (blend
     (list 'isa 'battery-goal 'task 'blend 'state 'start))
    (decision
     (list 'isa 'battery-goal 'task 'decision 'state 'start
           'cue (getf spec :cue)))
    (practice
     (list 'isa 'battery-goal 'task 'practice 'state 'start
           'target (intern (string-upcase (getf spec :target)))))))

(defun bench-full-stack-show-click (target cycle)
  (add-button-to-exp-window *bench-full-stack-window*
                            :text (string-upcase target)
                            :x (+ 5 (* 100 cycle))
                            :y 23
                            :action (list "full-stack-click" target)
                            :width 40
                            :height 24)
  (unless *bench-full-stack-device-installed*
    (install-device *bench-full-stack-window*)
    (start-hand-at-mouse)
    (setf *bench-full-stack-device-installed* t)))

(defun bench-full-stack-show-visual (target)
  (add-text-to-exp-window *bench-full-stack-window*
                          (string-upcase target) :x 50 :y 80))

(defun bench-full-stack-setup (seed config)
  (declare (ignore config))
  (bench-set-seed seed)
  (add-act-r-command "full-stack-key" 'bench-full-stack-key
                     "Full-stack benchmark key output monitor")
  (monitor-act-r-command "output-key" "full-stack-key")
  (add-act-r-command "full-stack-speech" 'bench-full-stack-speech
                     "Full-stack benchmark speech output monitor")
  (monitor-act-r-command "output-speech" "full-stack-speech")
  (add-act-r-command "full-stack-number-sims" 'bench-full-stack-number-sims
                     "Full-stack benchmark similarity hook")
  (add-act-r-command "full-stack-click" 'bench-full-stack-click
                     "Full-stack benchmark click action"))

(defun bench-full-stack-trial (kind spec cycle)
  (setf *bench-full-stack-response* nil
        *bench-full-stack-response-time* nil)
  (let ((setup-started (bench-now-ns))
        (deadline-at 0.0)
        expected)
    (case kind
      (click
       (setf expected (getf spec :target)))
      (visual
       (unless *bench-full-stack-visual-ready*
         (bench-full-stack-show-visual (getf spec :target))
         (setf *bench-full-stack-visual-ready* t))
       (setf expected (string-downcase (getf spec :target))
             deadline-at (+ (get-time t) *bench-full-stack-visual-deadline-ms*)))
      (audio
       (install-device (list "speech" "microphone"))
       (new-digit-sound (getf spec :digit))
       (setf expected (getf spec :expected)))
      (partial
       (set-parameter-value :mp 0.5)
       (setf expected (getf spec :expected)))
      (blend
       (setf expected (getf spec :expected)))
      (decision
       (set-parameter-value :ppm 20.0)
       (set-parameter-value :sim-hook "full-stack-number-sims")
       (install-device *bench-full-stack-window*)
       (setf expected (getf spec :expected)))
      (otherwise
       (install-device *bench-full-stack-window*)
       (setf expected (if (eq kind 'memory)
                          (getf spec :expected)
                          (getf spec :target)))))
    (goal-focus-fct (bench-full-stack-goal kind spec))
    (let ((setup-ns (bench-elapsed-ns setup-started))
          (start-time (get-time t))
          (run-started (bench-now-ns)))
      (if (eq kind 'visual)
          (run-full-time (/ *bench-full-stack-visual-deadline-ms* 1000.0))
          (run 5.0))
      (let* ((run-ns (bench-elapsed-ns run-started))
             (end-time (get-time t))
             (outcome *bench-full-stack-response*))
        (when (eq kind 'visual)
          (setf *bench-full-stack-response-time*
                (or *bench-full-stack-response-time* end-time)))
        (case kind
          (partial
           (setf outcome (buffer-slot-value 'goal 'result))
           (set-parameter-value :mp nil))
          (blend
           (setf outcome (buffer-slot-value 'goal 'result)))
          (decision
           (set-parameter-value :ppm nil)
           (set-parameter-value :sim-hook nil)
           (trigger-reward (if (bench-full-stack-correct kind outcome expected) 1 0))))
        (unless (eq kind 'decision)
          (trigger-reward 0))
        (list :reset-ns 0
              :setup-ns setup-ns
              :run-ns run-ns
              :model-time end-time
              :trial-time (- end-time start-time)
              :outcome outcome
              :expected expected
              :correct (bench-full-stack-correct kind outcome expected)
              :trial kind
              :cycle (1+ cycle)
              :block *bench-full-stack-block-index*)))))

(defun bench-full-stack-block (config)
  (let ((reset-started (bench-now-ns)))
    (reset)
    (let ((reset-ns (bench-elapsed-ns reset-started))
          (cycles (getf config :cycles 1))
          (full-cycles (getf config :full-cycles nil))
          (trials nil))
      (unless *bench-full-stack-window*
        (setf *bench-full-stack-window*
              (open-exp-window "Full-stack battery"
                               :visible nil :width 400 :height 300)))
      (incf *bench-full-stack-block-index*)
      (setf *bench-full-stack-device-installed* nil)
      (dotimes (cycle cycles)
        (let ((cycle-trials *bench-full-stack-cycle*))
          (unless (or (= cycle 0) full-cycles)
            (setf cycle-trials
                  (remove-if (lambda (item)
                               (member (first item) '(click visual)))
                             cycle-trials)))
          (unless (and (> cycle 0) (not full-cycles))
            (clear-exp-window *bench-full-stack-window*)
            (setf *bench-full-stack-click-ready* nil
                  *bench-full-stack-visual-ready* nil)
            (bench-full-stack-show-click "b" cycle)
            (setf *bench-full-stack-click-ready* t))
          (dolist (item cycle-trials)
            (let ((trial (bench-full-stack-trial (first item) (second item) cycle)))
              (setf (getf trial :reset-ns) (if (null trials) reset-ns 0))
              (push trial trials)))))
      (nreverse trials))))
