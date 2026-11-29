(in-package :cl-user)

(defparameter *bench-bst-stims*
  '((15 250 55 125) (10 155 22 101)
    (14 200 37 112) (22 200 32 114)
    (10 243 37 159) (22 175 40 73)
    (15 250 49 137) (10 179 32 105)
    (20 213 42 104) (14 237 51 116)
    (12 149 30 72)
    (14 237 51 121) (22 200 32 114)
    (14 200 37 112) (15 250 55 125)))

(defvar *bench-bst-target* nil)
(defvar *bench-bst-current-stick* nil)
(defvar *bench-bst-current-line* nil)
(defvar *bench-bst-done* nil)
(defvar *bench-bst-choice* nil)
(defvar *bench-bst-window* nil)

(defun bench-bst-build-display (a b c goal)
  (setf *bench-bst-target* goal
        *bench-bst-current-stick* 0
        *bench-bst-done* nil
        *bench-bst-choice* nil
        *bench-bst-current-line* nil
        *bench-bst-window* (open-exp-window "Building Sticks Task"
                                            :visible nil :width 600 :height 400))
  (add-button-to-exp-window *bench-bst-window* :text "A" :x 5 :y 23
                            :action (list "bst-ppm-button-pressed" a "under")
                            :height 24 :width 40)
  (add-button-to-exp-window *bench-bst-window* :text "B" :x 5 :y 48
                            :action (list "bst-ppm-button-pressed" b "over")
                            :height 24 :width 40)
  (add-button-to-exp-window *bench-bst-window* :text "C" :x 5 :y 73
                            :action (list "bst-ppm-button-pressed" c "under")
                            :height 24 :width 40)
  (add-button-to-exp-window *bench-bst-window* :text "Reset" :x 5 :y 123
                            :action "bst-ppm-reset-button-pressed"
                            :height 24 :width 65)
  (add-line-to-exp-window *bench-bst-window* (list 75 35) (list (+ a 75) 35) 'black)
  (add-line-to-exp-window *bench-bst-window* (list 75 60) (list (+ b 75) 60) 'black)
  (add-line-to-exp-window *bench-bst-window* (list 75 85) (list (+ c 75) 85) 'black)
  (add-line-to-exp-window *bench-bst-window* (list 75 110) (list (+ goal 75) 110) 'green))

(defun bench-bst-update-line ()
  (cond ((= *bench-bst-current-stick* *bench-bst-target*)
         (setf *bench-bst-done* t)
         (modify-line-for-exp-window *bench-bst-current-line*
                                     (list 75 135)
                                     (list (+ *bench-bst-target* 75) 135))
         (add-text-to-exp-window *bench-bst-window* "Done" :x 180 :y 200))
        ((zerop *bench-bst-current-stick*)
         (when *bench-bst-current-line*
           (remove-items-from-exp-window *bench-bst-window*
                                         *bench-bst-current-line*)
           (setf *bench-bst-current-line* nil)))
        (*bench-bst-current-line*
         (modify-line-for-exp-window *bench-bst-current-line*
                                     (list 75 135)
                                     (list (+ *bench-bst-current-stick* 75) 135)))
        (t
         (setf *bench-bst-current-line*
               (add-line-to-exp-window *bench-bst-window*
                                       (list 75 135)
                                       (list (+ *bench-bst-current-stick* 75) 135)
                                       'blue)))))

(defun bench-bst-button-pressed (length direction)
  (unless *bench-bst-choice*
    (setf *bench-bst-choice* direction))
  (unless *bench-bst-done*
    (if (> *bench-bst-current-stick* *bench-bst-target*)
        (decf *bench-bst-current-stick* length)
        (incf *bench-bst-current-stick* length))
    (bench-bst-update-line)))

(defun bench-bst-reset-display ()
  (unless *bench-bst-done*
    (setf *bench-bst-current-stick* 0)
    (bench-bst-update-line)))


(defun bench-bst-compute-difference (&optional argument)
  (declare (ignore argument))
  (let* ((chunk (buffer-read 'imaginal))
         (new-chunk (copy-chunk-fct chunk)))
    (mod-chunk-fct new-chunk
                   (list 'difference
                         (abs (- (chunk-slot-value-fct chunk 'length)
                                 (chunk-slot-value-fct chunk 'goal-length)))))
    new-chunk))

(defun bench-bst-setup (seed config)
  (declare (ignore config))
  (bench-set-seed seed)
  (add-act-r-command "bst-ppm-button-pressed" 'bench-bst-button-pressed
                     "Building Sticks benchmark choice button")
  (add-act-r-command "bst-ppm-reset-button-pressed" 'bench-bst-reset-display
                     "Building Sticks benchmark reset button")
  (add-act-r-command "bst-number-sims" 'bst-number-sims
                     "Building Sticks benchmark similarity hook")
  (add-act-r-command "bst-compute-difference" 'bench-bst-compute-difference
                     "Building Sticks benchmark imaginal action"))

(defun bench-bst-trial (stim index reset-ns)
  (let ((setup-started (bench-now-ns)))
    (apply #'bench-bst-build-display stim)
    (install-device *bench-bst-window*)
    (start-hand-at-mouse)
    (let ((setup-ns (bench-elapsed-ns setup-started))
          (run-started (bench-now-ns)))
      (run 60.0)
      (let ((run-ns (bench-elapsed-ns run-started)))
        (list :reset-ns (if (zerop index) reset-ns 0)
              :setup-ns setup-ns
              :run-ns run-ns
              :model-time (get-time t)
              :outcome *bench-bst-choice*
              :done (and *bench-bst-done* t))))))

(defun bench-bst-block (config)
  (declare (ignore config))
  (let ((reset-started (bench-now-ns)))
    (reset)
    (let ((reset-ns (bench-elapsed-ns reset-started)))
      (loop for stim in *bench-bst-stims*
            for index from 0
            collect (bench-bst-trial stim index reset-ns)))))
