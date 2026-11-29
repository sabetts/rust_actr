(in-package :cl-user)

(defparameter *bench-sperling-letters*
  '("B" "C" "D" "F" "G" "H" "J" "K" "L" "M" "N"
    "P" "Q" "R" "S" "T" "V" "W" "X" "Y" "Z"))

(defparameter *bench-sperling-onsets* '(0.0 0.15 0.30 1.0))

(defvar *bench-sperling-responses* nil)
(defvar *bench-sperling-window* nil)

(defun bench-sperling-record-key (model key)
  (declare (ignore model))
  (unless (string-equal key "space")
    (push (string-downcase (string key)) *bench-sperling-responses*)))

(defun bench-sperling-setup (seed config)
  (declare (ignore config))
  (bench-set-seed seed)
  (add-act-r-command "sperling-response" 'bench-sperling-record-key
                     "Sperling benchmark key output monitor")
  (monitor-act-r-command "output-key" "sperling-response"))

(defun bench-sperling-trial (onset)
  (let ((reset-started (bench-now-ns)))
    (reset)
    (let* ((reset-ns (bench-elapsed-ns reset-started))
           (setup-started (bench-now-ns))
           (letters (permute-list (copy-list *bench-sperling-letters*)))
           (row (act-r-random 3))
           (answers nil))
      (setf *bench-sperling-window*
            (open-exp-window "Sperling Experiment" :visible nil))
      (dotimes (i 3)
        (dotimes (j 4)
          (let ((text (nth (+ j (* i 4)) letters)))
            (when (= i row)
              (push text answers))
            (add-text-to-exp-window *bench-sperling-window* text
                                    :x (+ 75 (* j 50))
                                    :y (+ 100 (* i 50))))))
      (install-device *bench-sperling-window*)
      (let ((freq (case row (0 2000) (1 1000) (t 500))))
        (new-tone-sound freq .5 onset)
        (schedule-event-relative (+ 900 (act-r-random 200))
                                 "clear-exp-window"
                                 :params (list *bench-sperling-window*)
                                 :time-in-ms t)
        (setf *bench-sperling-responses* nil)
        (let ((setup-ns (bench-elapsed-ns setup-started))
              (run-started (bench-now-ns)))
          (run 30.0)
          (let* ((run-ns (bench-elapsed-ns run-started))
                 (score (loop for answer in answers
                              count (member answer *bench-sperling-responses*
                                            :test #'string-equal))))
            (list :reset-ns reset-ns
                  :setup-ns setup-ns
                  :run-ns run-ns
                  :model-time (get-time t)
                  :outcome score
                  :onset onset
                  :row row
                  :answers (nreverse answers)
                  :responses (if *bench-sperling-responses* (copy-list *bench-sperling-responses*) (bench-raw "[]")))))))))

(defun bench-sperling-block (config)
  (declare (ignore config))
  (loop for onset in (permute-list (copy-list *bench-sperling-onsets*))
        collect (bench-sperling-trial onset)))
