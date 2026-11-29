(in-package :cl-user)

(defparameter *bench-semantic-dynamic-goals* '("g1" "g2" "g3" "g2"))

(defun bench-semantic-dynamic-setup (seed config)
  (declare (ignore config))
  (bench-set-seed seed))

(defun bench-semantic-dynamic-block (config)
  (declare (ignore config))
  (reset)
  (loop for goal in *bench-semantic-dynamic-goals*
        collect
        (let ((setup-started (bench-now-ns)))
          (goal-focus-fct (intern (string-upcase goal)))
          (let ((setup-ns (bench-elapsed-ns setup-started))
                (run-started (bench-now-ns)))
            (run 10.0)
            (let ((run-ns (bench-elapsed-ns run-started)))
              (bench-time-trial 0 setup-ns run-ns
                                (buffer-slot-value 'goal 'answer)))))))
